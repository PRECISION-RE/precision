use super::immutable_records::merge_immutable_records;
use crate::RecordFileError;
use crate::{ConflictFile, MergeError};

/// Immutable conflict review union preserving all-parent additions and explicit removals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictMerge {
    merged: ConflictFile,
}
impl ConflictMerge {
    /// Newly added reviews union; a base review survives only when both sides retain it.
    ///
    /// # Errors
    /// [`MergeError::ConflictMismatch`] for distinct file identities, or canonical record refusal.
    pub fn merge(
        base: Option<&ConflictFile>,
        ours: &ConflictFile,
        theirs: &ConflictFile,
    ) -> Result<Self, MergeError> {
        Self::merge_parents(base, ours, &[theirs])
    }

    /// Added reviews union; ancestor reviews survive only when every actual parent retains them.
    ///
    /// # Errors
    ///
    /// Distinct file identities and canonical record refusals remain typed.
    pub fn merge_parents(
        base: Option<&ConflictFile>,
        first: &ConflictFile,
        remaining: &[&ConflictFile],
    ) -> Result<Self, MergeError> {
        let conflict = first.conflict();
        let empty = ConflictFile::empty(conflict);
        let base = base.unwrap_or(&empty);
        if base.conflict() != conflict || remaining.iter().any(|file| file.conflict() != conflict) {
            return Err(MergeError::ConflictMismatch);
        }
        let parent_reviews: Vec<_> = remaining
            .iter()
            .map(|file| file.acknowledgements())
            .collect();
        let retained = merge_immutable_records(
            base.acknowledgements(),
            first.acknowledgements(),
            &parent_reviews,
        )
        .map_err(|source| {
            MergeError::WriteConflict(RecordFileError::Record { line: 0, source }.into())
        })?;
        Ok(Self {
            merged: ConflictFile::new(conflict, retained).map_err(MergeError::WriteConflict)?,
        })
    }
    /// Merged records in canonical order.
    #[must_use]
    pub const fn merged(&self) -> &ConflictFile {
        &self.merged
    }
}
