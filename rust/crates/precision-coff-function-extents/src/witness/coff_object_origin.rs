use precision_binary_model::InputIdentity;
use precision_coff::CoffArchiveMember;

/// Where the original object of an extent was found: as a standalone file, or as an archive member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoffObjectOrigin {
    /// The object is a file of its own, not a member of any archive.
    Standalone,
    /// The object is the member at `ordinal` in the archive, numbered as the archive owner numbers members.
    ArchiveMember {
        /// SHA-256 identity of the complete archive bytes.
        archive: InputIdentity,
        /// Zero-based physical position of the member, counting hidden metadata members.
        ordinal: u64,
    },
}

impl CoffObjectOrigin {
    /// The origin of the object that is the payload of `member`, from the member's own identity and position.
    #[must_use]
    pub fn of_archive_member(member: &CoffArchiveMember<'_>) -> Self {
        Self::ArchiveMember {
            archive: member.archive_identity.identity(),
            ordinal: member.ordinal,
        }
    }
}
