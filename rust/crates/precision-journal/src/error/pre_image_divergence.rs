use precision_project_format::ProjectFile;

use crate::digest::ContentDigest;
use crate::numbering::Sequence;

/// An entry refused because a file it changes holds neither its pre-image nor its post-image.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "entry {sequence} is refused: the file {file:?} holds {found}, not the {expected} it replaces"
)]
pub struct PreImageDivergence {
    /// The entry that was refused.
    pub sequence: Sequence,
    /// The file whose content changed outside the journal.
    pub file: ProjectFile,
    /// Digest of the pre-image the entry replaces.
    pub expected: ContentDigest,
    /// Digest of the content found in the tree.
    pub found: ContentDigest,
}
