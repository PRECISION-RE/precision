use precision_binary_model::{InputIdentity, InputIdentityHasher};

use super::diverged_file::DivergedFile;
use crate::numbering::Sequence;
use crate::revision::RevisionName;

/// A recorded entry that cannot be written until a user chooses, because of what the tree or its revision holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingDivergence {
    pub(crate) sequence: Sequence,
    pub(crate) recorded_base: Option<RevisionName>,
    pub(crate) current_base: Option<RevisionName>,
    pub(crate) files: Vec<DivergedFile>,
}

impl PendingDivergence {
    /// Binds the choice to the revisions, names and exact bytes a person inspected.
    ///
    /// The entry number alone stays the same when an editor saves again.
    /// Optional values carry a presence byte so a missing file differs from an empty one.
    #[must_use]
    pub fn identity(&self) -> InputIdentity {
        let mut hash = InputIdentityHasher::new();
        hash.update(b"precision.pending-divergence.v1");
        hash.update(&self.sequence.key());
        let mut field = |value: Option<&[u8]>| {
            hash.update(&[u8::from(value.is_some())]);
            if let Some(bytes) = value {
                hash.update(&(bytes.len() as u64).to_be_bytes());
                hash.update(bytes);
            }
        };
        for revision in [self.recorded_base(), self.current_base()] {
            field(revision.map(|name| name.as_str().as_bytes()));
        }
        for file in &self.files {
            field(Some(file.file().relative_path().as_bytes()));
            field(file.tree());
            field(file.recorded());
        }
        hash.finish()
    }

    /// The pending entry.
    #[must_use]
    pub const fn sequence(&self) -> Sequence {
        self.sequence
    }

    /// The revision the entry was made on.
    #[must_use]
    pub const fn recorded_base(&self) -> Option<&RevisionName> {
        self.recorded_base.as_ref()
    }

    /// The revision the project is on.
    #[must_use]
    pub const fn current_base(&self) -> Option<&RevisionName> {
        self.current_base.as_ref()
    }

    /// Whether the project left the revision the entry was made on.
    #[must_use]
    pub fn base_moved(&self) -> bool {
        self.recorded_base != self.current_base
    }

    /// The files that another program changed, empty when the revision alone moved.
    #[must_use]
    pub fn files(&self) -> &[DivergedFile] {
        &self.files
    }
}
