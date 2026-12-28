use object::SectionIndex;
use precision_binary_model::{AddressError, ByteCount, FileOffset};

use crate::CoffSectionOffset;

/// Exact refusal of a section-relative span, with the original section coordinates that caused it.
#[derive(Debug, thiserror::Error)]
pub enum CoffSectionRangeError {
    /// The section declares bytes that the object does not back, so no file position exists.
    #[error("COFF section {section:?} has no original backing")]
    Unbacked {
        /// Original one-based section index.
        section: SectionIndex,
    },
    /// The span holds no bytes, so it names no file-image range.
    #[error("COFF section {section:?} span at {offset:?} is empty")]
    Empty {
        /// Original one-based section index.
        section: SectionIndex,
        /// Section-relative start of the empty span.
        offset: CoffSectionOffset,
    },
    /// The span extends past the original backing of the section.
    #[error(
        "COFF section {section:?} span at {offset:?} of {length:?} exceeds its {backed:?} backing"
    )]
    OutsideBacking {
        /// Original one-based section index.
        section: SectionIndex,
        /// Section-relative start of the span.
        offset: CoffSectionOffset,
        /// Length of the span.
        length: ByteCount,
        /// Complete original backing length.
        backed: ByteCount,
    },
    /// The file position of the section start plus the offset is not representable.
    #[error("COFF section {section:?} at {origin:?} overflows by {offset:?}")]
    FilePosition {
        /// Original one-based section index.
        section: SectionIndex,
        /// Original file position of the section backing.
        origin: FileOffset,
        /// Section-relative start of the span.
        offset: CoffSectionOffset,
    },
    /// The file-image range of the span is not representable in the address space.
    #[error("COFF section {section:?} span at {offset:?} of {length:?} is not representable")]
    NotRepresentable {
        /// Original one-based section index.
        section: SectionIndex,
        /// Section-relative start of the span.
        offset: CoffSectionOffset,
        /// Length of the span.
        length: ByteCount,
        /// Address-space refusal of the range.
        #[source]
        source: AddressError,
    },
}
