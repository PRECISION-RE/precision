use std::collections::BTreeSet;

use precision_resource_bounds::ResourceBounds;

use super::{MergeVersionReader, MergeVersions};
use crate::layout::{EntityPath, EvidencePath, ProjectFile};
use crate::merge::entity::EntityContentMerge;
use crate::merge::immutable_records::merge_immutable_records;
use crate::{
    ConflictMerge, ConflictPath, ManifestMerge, MergeError, MergeRecord, MergeRecordId,
    MergeRecordSetMerge, MergeReviewFile, MergeReviewFileError, MergeReviewPath, MergeSide,
    RecordFileError,
};

/// Canonical merged bytes and fresh or carried evidence for one project file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMerge {
    bytes: Vec<u8>,
    records: MergeRecordSetMerge,
}

impl FileMerge {
    /// Merges the three versions of the file at `path`, a project-relative path joined by `/`.
    ///
    /// Empty bytes represent absent content, including an absent ancestor or removed entity claims.
    /// Merged canonical output satisfies the configured reader bounds before bytes are returned.
    ///
    /// # Errors
    ///
    /// [`MergeError`] for an invalid project path, refused input or refused merged output.
    pub fn merge(
        path: &str,
        base: &[u8],
        ours: &[u8],
        theirs: &[u8],
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        Self::merge_versions(path, &MergeVersions::binary(base, ours, theirs), bounds)
    }

    /// Merges every actual parent against the ancestor without pairwise intermediate sides.
    ///
    /// The first parent is required; remaining parents may be empty for a single-parent projection.
    /// Empty entity and review bytes represent absence; an actual manifest must remain readable.
    /// Complete canonical output satisfies the configured reader bounds.
    ///
    /// # Errors
    ///
    /// Refused input names its zero-based actual parent index; ancestor and output errors remain typed.
    pub fn merge_parents(
        path: &str,
        base: &[u8],
        first: &[u8],
        remaining: &[&[u8]],
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        Self::merge_versions(
            path,
            &MergeVersions::parents(base, first, remaining),
            bounds,
        )
    }

    fn merge_versions(
        path: &str,
        versions: &MergeVersions<'_>,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        match ProjectFile::classify(path)? {
            ProjectFile::Entity(entity) => Self::merge_entity(entity, versions, bounds),
            ProjectFile::Manifest => Self::merge_manifest(versions, bounds),
            ProjectFile::Conflict(conflict) => Self::merge_conflict(conflict, versions, bounds),
            ProjectFile::MergeReview(review) => Self::merge_merge_review(review, versions, bounds),
            ProjectFile::Evidence(evidence) => Self::merge_evidence(evidence, versions),
        }
    }

    /// The merged bytes, in canonical form.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Whether this merge introduces evidence whose identity no actual parent already held.
    #[must_use]
    pub fn conflicted(&self) -> bool {
        !self.records.new_records().is_empty()
    }

    /// Complete generated records requiring a fresh conflict notification.
    #[must_use]
    pub fn new_records(&self) -> &[MergeRecord] {
        self.records.new_records()
    }

    /// Complete carried evidence that does not require another conflict notification.
    #[must_use]
    pub fn carried_records(&self) -> &[MergeRecord] {
        self.records.carried_records()
    }

    /// Exact evidence identities recomputed from these inputs, including already known contests.
    /// Older carried evidence does not enter this set.
    #[must_use]
    pub const fn recomputed_record_ids(&self) -> &BTreeSet<MergeRecordId> {
        self.records.generated_record_ids()
    }

    fn merge_entity(
        entity: EntityPath,
        versions: &MergeVersions<'_>,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        let reader = MergeVersionReader::new(bounds);
        let base = reader.entity(&entity, MergeSide::Base, versions.base())?;
        let (first, remaining) =
            versions.read_parents(|side, bytes| reader.entity(&entity, side, bytes))?;
        let remaining: Vec<_> = remaining.iter().collect();
        let merge = EntityContentMerge::merge(Some(&base), &first, &remaining, bounds)?;
        Ok(Self {
            bytes: merge
                .merged
                .to_bytes_bounded(bounds)
                .map_err(MergeError::WriteEntity)?,
            records: merge.records,
        })
    }

    fn merge_conflict(
        path: ConflictPath,
        versions: &MergeVersions<'_>,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        let reader = MergeVersionReader::new(bounds);
        let base = reader.conflict(&path, MergeSide::Base, versions.base())?;
        let (first, remaining) =
            versions.read_parents(|side, bytes| reader.conflict(&path, side, bytes))?;
        let remaining: Vec<_> = remaining.iter().collect();
        let merge = ConflictMerge::merge_parents(Some(&base), &first, &remaining)?;
        Ok(Self {
            bytes: merge
                .merged()
                .to_bytes_bounded(bounds)
                .map_err(MergeError::WriteConflict)?,
            records: MergeRecordSetMerge::default(),
        })
    }

    fn merge_manifest(
        versions: &MergeVersions<'_>,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        let reader = MergeVersionReader::new(bounds);
        let base = reader.manifest_base(versions.base())?;
        let (first, remaining) =
            versions.read_parents(|side, bytes| reader.manifest(side, bytes))?;
        let remaining: Vec<_> = remaining.iter().collect();
        let merge = ManifestMerge::merge_parents(base.as_ref(), &first, &remaining, bounds)?;
        Ok(Self {
            bytes: merge
                .merged()
                .to_bytes_bounded(bounds)
                .map_err(MergeError::WriteManifest)?,
            records: merge.records().clone(),
        })
    }

    fn merge_merge_review(
        path: MergeReviewPath,
        versions: &MergeVersions<'_>,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        let reader = MergeVersionReader::new(bounds);
        let write =
            |source: MergeReviewFileError| MergeError::WriteMergeReview(Box::new(source).into());
        let base = reader.merge_review(&path, MergeSide::Base, versions.base())?;
        let (first, remaining) =
            versions.read_parents(|side, bytes| reader.merge_review(&path, side, bytes))?;
        let remaining: Vec<_> = remaining.iter().map(MergeReviewFile::reviews).collect();
        let retained = merge_immutable_records(base.reviews(), first.reviews(), &remaining)
            .map_err(|source| write(RecordFileError::Record { line: 0, source }.into()))?;
        let merged = MergeReviewFile::new(path.record(), retained).map_err(write)?;
        Ok(Self {
            bytes: merged.to_bytes_bounded(bounds).map_err(write)?,
            records: MergeRecordSetMerge::default(),
        })
    }

    /// Content-addressed evidence holds one content per path, so absent versions contribute nothing and every
    /// present version must carry the same bytes.
    fn merge_evidence(
        path: EvidencePath,
        versions: &MergeVersions<'_>,
    ) -> Result<Self, MergeError> {
        let (first, remaining) =
            versions.read_parents(|_, bytes| Ok::<Vec<u8>, MergeError>(bytes.to_vec()))?;
        let mut present = std::iter::once(versions.base().to_vec())
            .chain(std::iter::once(first))
            .chain(remaining)
            .filter(|bytes| !bytes.is_empty());
        let bytes = present.next().unwrap_or_default();
        if present.any(|other| other != bytes) {
            return Err(MergeError::EvidenceVersionsDiffer {
                path: path.relative_path(),
            });
        }
        Ok(Self {
            bytes,
            records: MergeRecordSetMerge::default(),
        })
    }
}
