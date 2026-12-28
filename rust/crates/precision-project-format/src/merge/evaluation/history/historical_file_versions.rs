use precision_resource_bounds::ResourceBounds;

use crate::merge::file::MergeVersionReader;
use crate::{
    EntityMergeEvaluation, FileMerge, ManifestMergeEvaluation, MergeError, MergeProvenance,
    MergeRecord, MergeRecordError, MergeSide, ProjectFile,
};

/// Exact canonical file family and bounded semantic inputs of one historical merge path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalFileVersions {
    pub(super) file: ProjectFile,
    pub(super) ancestor: Vec<u8>,
    pub(super) parents: Vec<Vec<u8>>,
    pub(super) committed: Vec<u8>,
}

impl HistoricalFileVersions {
    pub(in crate::merge::evaluation) fn findings(
        &self,
        provenance: &MergeProvenance,
        bounds: &ResourceBounds,
    ) -> Result<Vec<MergeRecord>, MergeError> {
        let (first, remaining) =
            self.parents
                .split_first()
                .ok_or(MergeRecordError::EvaluationParentCount {
                    count: self.parents.len(),
                })?;
        let remaining: Vec<_> = remaining.iter().map(Vec::as_slice).collect();
        let reader = MergeVersionReader::new(bounds);
        let validate_immutable = || {
            FileMerge::merge_parents(
                &self.file.relative_path(),
                self.ancestor(),
                first,
                &remaining,
                bounds,
            )
            .map(|_| ())
        };
        match self.file {
            ProjectFile::Entity(path) => EntityMergeEvaluation::evaluate_bytes(
                &path,
                self.ancestor(),
                first,
                &remaining,
                self.committed(),
                bounds,
            )?
            .findings(provenance, bounds),
            ProjectFile::Manifest => ManifestMergeEvaluation::evaluate_bytes(
                self.ancestor(),
                first,
                &remaining,
                self.committed(),
                bounds,
            )?
            .findings(provenance, bounds),
            ProjectFile::Conflict(path) => {
                validate_immutable()?;
                reader.conflict(&path, MergeSide::Committed, self.committed())?;
                Ok(Vec::new())
            }
            ProjectFile::MergeReview(path) => {
                validate_immutable()?;
                reader.merge_review(&path, MergeSide::Committed, self.committed())?;
                Ok(Vec::new())
            }
            ProjectFile::Evidence(_) => {
                // The path is the digest of the bytes it names, so the file cannot change across history.
                validate_immutable()?;
                Ok(Vec::new())
            }
        }
    }

    /// Canonical file family and subject identity observed in the historical path domain.
    #[must_use]
    pub const fn file(&self) -> ProjectFile {
        self.file
    }

    /// Reconstructed ancestor bytes, empty only for genuine absent ancestry or content.
    #[must_use]
    pub fn ancestor(&self) -> &[u8] {
        &self.ancestor
    }

    /// Exact real parent bytes in the commit's original parent order.
    #[must_use]
    pub fn parents(&self) -> &[Vec<u8>] {
        &self.parents
    }

    /// Exact committed bytes, empty when this path is absent in the original merge.
    #[must_use]
    pub fn committed(&self) -> &[u8] {
        &self.committed
    }
}
