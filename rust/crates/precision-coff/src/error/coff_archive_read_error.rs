use object::read::archive::ArchiveKind;
use precision_binary_model::{ByteCount, FileOffset};
use precision_pass_host::PassStop;

/// Physical archive framing refusal, retaining original positions and native causes.
#[derive(Debug, thiserror::Error)]
pub enum CoffArchiveReadError {
    /// The maintained archive parser refuses the original input.
    #[error("the archive could not be read")]
    Archive(#[source] object::read::Error),
    /// This reader cannot qualify physical framing for the actual native layout.
    #[error("physical archive layout {kind:?} is unsupported")]
    UnsupportedLayout {
        /// Actual maintained archive classification.
        kind: ArchiveKind,
    },
    /// The native ordinary-member parser fails before a physical boundary is available.
    #[error("the first ordinary archive member could not be read")]
    FirstMember(#[source] object::read::Error),
    /// A native header reference does not identify a complete span in this input.
    #[error("an archive header has no original input position")]
    HeaderOrigin,
    /// The physical member ordinal exceeds its representable domain.
    #[error("archive member ordinal {ordinal} cannot advance")]
    OrdinalOverflow {
        /// Original physical ordinal.
        ordinal: u64,
    },
    /// The physical common header is truncated.
    #[error("archive header at {offset:?} is truncated")]
    HeaderBacking {
        /// Original header position.
        offset: FileOffset,
    },
    /// The original header has an invalid terminator.
    #[error("archive header at {offset:?} has invalid terminator {actual:?}")]
    HeaderTerminator {
        /// Original header position.
        offset: FileOffset,
        /// Complete original terminator.
        actual: [u8; 2],
    },
    /// The declared size is not decimal ASCII digits.
    #[error("archive header at {offset:?} has invalid size digits")]
    SizeDigits {
        /// Original header position.
        offset: FileOffset,
    },
    /// Decimal size parsing fails on the original field.
    #[error("archive header at {offset:?} has an unrepresentable size")]
    SizeNumber {
        /// Original header position.
        offset: FileOffset,
        /// Original standard integer-parser cause.
        #[source]
        source: std::num::ParseIntError,
    },
    /// A physical header/payload addition exceeds the host address domain.
    #[error("archive member at {offset:?} has overflowing declared size {size:?}")]
    SpanOverflow {
        /// Original header position.
        offset: FileOffset,
        /// Original declared size.
        size: ByteCount,
    },
    /// Declared payload bytes are not fully backed by this archive.
    #[error("archive member at {offset:?} lacks its complete {size:?} payload")]
    PayloadBacking {
        /// Original header position.
        offset: FileOffset,
        /// Original declared size.
        size: ByteCount,
    },
    /// A member's required odd-size alignment byte is missing.
    #[error("archive member at {offset:?} lacks its alignment byte")]
    MissingPadding {
        /// Original header position.
        offset: FileOffset,
    },
    /// Native name or thin-member interpretation fails at a known physical position.
    #[error("archive member at {offset:?} could not be read")]
    Member {
        /// Original header position.
        offset: FileOffset,
        /// Native member-parser cause.
        #[source]
        source: object::read::Error,
    },
    /// Original cumulative resource/deadline refusal.
    #[error("archive reading stopped")]
    Stopped(#[from] PassStop),
}
