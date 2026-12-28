use precision_binary_model::{ByteCount, FileOffset};
use precision_reproducibility::FrozenInputIdentity;

/// Original in-archive bytes or an explicit external thin-member prerequisite.
#[derive(Debug, Clone, Copy)]
pub enum CoffArchiveBacking<'data> {
    /// Complete original bytes, including a genuinely backed empty member.
    Backed {
        /// Exact start in the original archive.
        offset: FileOffset,
        /// Complete original payload.
        bytes: &'data [u8],
        /// Complete payload digest; no name or path participates.
        identity: FrozenInputIdentity,
    },
    /// An external thin member whose bytes were never opened or fabricated.
    Missing {
        /// Declared external payload size, excluding an embedded name.
        size: ByteCount,
    },
}
