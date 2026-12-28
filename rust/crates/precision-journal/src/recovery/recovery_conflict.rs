use std::path::PathBuf;

use precision_project_format::ProjectFile;
use thiserror::Error;

use crate::digest::ContentDigest;
use crate::numbering::Sequence;
use crate::revision::RevisionName;

/// Why recovery refuses to replay a pending entry: replaying it would overwrite work it was not made on.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RecoveryConflict {
    /// The entry was made on another revision than the one the project is on now.
    #[error(
        "the pending entry {sequence} was made on {recorded:?} but the project is on {current:?}"
    )]
    BaseMoved {
        /// The pending entry.
        sequence: Sequence,
        /// Revision the entry was made on.
        recorded: Option<RevisionName>,
        /// Revision the project is on.
        current: Option<RevisionName>,
    },
    /// A file holds neither the content the entry expects nor the content it writes.
    #[error(
        "the file {} was changed outside the journal and is kept: it holds {found}, which is neither the \
         {expected_before} that entry {sequence} expects nor the {expected_after} it writes",
        .file.relative_path()
    )]
    FileDiverged {
        /// The pending entry.
        sequence: Sequence,
        /// The file that diverged.
        file: ProjectFile,
        /// Digest of the content the entry expects to replace.
        expected_before: ContentDigest,
        /// Digest of the content the entry writes.
        expected_after: ContentDigest,
        /// Digest of the content found.
        found: ContentDigest,
    },
    /// Another program changed a file while the entry replaced it, and then its name again.
    #[error(
        "the file {} was changed outside the journal while entry {sequence} replaced it: one version has the name, \
         the other is kept as {}",
        .file.relative_path(),
        .kept.display()
    )]
    VersionKept {
        /// The pending entry.
        sequence: Sequence,
        /// The changed file.
        file: ProjectFile,
        /// Where the version that no longer has the name is.
        kept: PathBuf,
    },
}
