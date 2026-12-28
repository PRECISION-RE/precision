use crate::ContentDigest;
use precision_claims::{ConflictAcknowledgement, ConflictId};
use precision_project_format::{ConflictFile, ConflictFileError};
use serde::{Deserialize, Serialize};

/// Complete canonical before/after review sets for replay, checkpoint and undo.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConflictChange {
    conflict: ConflictId,
    before: Vec<ConflictAcknowledgement>,
    after: Vec<ConflictAcknowledgement>,
}
impl ConflictChange {
    /// Complete retained participant evidence from both review images.
    pub(crate) fn claim_evidence(&self) -> impl Iterator<Item = &precision_claims::Claim> {
        self.before
            .iter()
            .chain(&self.after)
            .flat_map(ConflictAcknowledgement::claims)
    }

    /// Complete change between review files of the same conflict.
    #[must_use]
    pub fn between(before: &ConflictFile, after: &ConflictFile) -> Self {
        Self {
            conflict: after.conflict(),
            before: before.acknowledgements().to_vec(),
            after: after.acknowledgements().to_vec(),
        }
    }
    /// Conflict whose canonical file changes.
    #[must_use]
    pub const fn conflict(&self) -> ConflictId {
        self.conflict
    }
    /// Original canonical file, empty when absent.
    ///
    /// # Errors
    /// [`ConflictFileError`] when retained records name another conflict or cannot encode canonically.
    pub fn before_file(&self) -> Result<ConflictFile, ConflictFileError> {
        ConflictFile::new(self.conflict, self.before.iter().cloned())
    }
    /// Resulting canonical file, empty when deleted.
    ///
    /// # Errors
    /// [`ConflictFileError`] when retained records name another conflict or cannot encode canonically.
    pub fn after_file(&self) -> Result<ConflictFile, ConflictFileError> {
        ConflictFile::new(self.conflict, self.after.iter().cloned())
    }
    /// Required pre-image digest, including canonical newline bytes.
    ///
    /// # Errors
    /// [`ConflictFileError`] for invalid stored review evidence.
    pub fn before_digest(&self) -> Result<ContentDigest, ConflictFileError> {
        Ok(ContentDigest::of(&self.before_file()?.to_bytes()?))
    }
    /// Resulting file digest, including canonical newline bytes.
    ///
    /// # Errors
    /// [`ConflictFileError`] for invalid stored review evidence.
    pub fn after_digest(&self) -> Result<ContentDigest, ConflictFileError> {
        Ok(ContentDigest::of(&self.after_file()?.to_bytes()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn absent_review_preimages_round_trip_and_digest_as_empty_content() {
        let conflict = "ab".repeat(32).parse().unwrap();
        let empty = ConflictFile::empty(conflict);
        let change = ConflictChange::between(&empty, &empty);
        assert_eq!(change.conflict(), conflict);
        assert_eq!(change.before_file().unwrap(), empty);
        assert_eq!(change.after_file().unwrap(), empty);
        assert_eq!(change.before_digest().unwrap(), ContentDigest::of(b""));
        assert_eq!(change.after_digest().unwrap(), ContentDigest::of(b""));
        let bytes = precision_project_format::encode_record(&change).unwrap();
        assert_eq!(
            precision_project_format::decode_record::<ConflictChange>(&bytes).unwrap(),
            change
        );
    }
}
