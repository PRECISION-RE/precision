use bon::Builder;
use precision_binary_model::{ByteCount, FileOffset};
use precision_reproducibility::FrozenInputIdentity;

use super::{CoffArchiveBacking, CoffArchiveMemberKind};

/// One physical member, preserving metadata members and repeated name positions.
#[derive(Debug, Clone, Copy, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffArchiveMember<'data> {
    /// Complete original archive identity.
    pub archive_identity: FrozenInputIdentity,
    /// Zero-based physical position, counting hidden metadata members.
    pub ordinal: u64,
    /// Exact original common-header position.
    pub header_offset: FileOffset,
    /// Complete original header, including encoded name and size fields.
    pub header: &'data object::archive::Header,
    /// Native resolved ordinary name; hidden metadata keeps only its raw encoding.
    pub name: Option<&'data [u8]>,
    /// Original declared size, including any embedded BSD name.
    pub declared_size: ByteCount,
    /// Original physical role, never an inferred executable-body classification.
    pub kind: CoffArchiveMemberKind,
    /// Complete payload identity or explicit missing external bytes.
    pub backing: CoffArchiveBacking<'data>,
}
