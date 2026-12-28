use precision_resource_bounds::ResourceBounds;

use crate::{
    ConflictFile, ConflictPath, EntityFile, EntityPath, MergeError, MergeReviewFile,
    MergeReviewPath, MergeSide, ProjectManifest,
};

/// Bounded canonical version readers with family-specific absence rules and original side-labelled causes.
pub(in crate::merge) struct MergeVersionReader<'a> {
    bounds: &'a ResourceBounds,
}

impl<'a> MergeVersionReader<'a> {
    pub(in crate::merge) const fn new(bounds: &'a ResourceBounds) -> Self {
        Self { bounds }
    }

    pub(in crate::merge) fn entity(
        &self,
        path: &EntityPath,
        side: MergeSide,
        bytes: &[u8],
    ) -> Result<EntityFile, MergeError> {
        if bytes.is_empty() {
            Ok(EntityFile::empty(path.element()))
        } else {
            EntityFile::parse(path.element(), bytes, self.bounds)
                .map_err(|source| MergeError::Entity { side, source })
        }
    }

    pub(in crate::merge) fn conflict(
        &self,
        path: &ConflictPath,
        side: MergeSide,
        bytes: &[u8],
    ) -> Result<ConflictFile, MergeError> {
        if bytes.is_empty() {
            Ok(ConflictFile::empty(path.conflict()))
        } else {
            ConflictFile::parse(path.conflict(), bytes, self.bounds)
                .map_err(|source| MergeError::Conflict { side, source })
        }
    }

    pub(in crate::merge) fn manifest(
        &self,
        side: MergeSide,
        bytes: &[u8],
    ) -> Result<ProjectManifest, MergeError> {
        ProjectManifest::parse(bytes, self.bounds)
            .map_err(|source| MergeError::Manifest { side, source })
    }

    pub(in crate::merge) fn manifest_base(
        &self,
        bytes: &[u8],
    ) -> Result<Option<ProjectManifest>, MergeError> {
        if bytes.is_empty() {
            Ok(None)
        } else {
            self.manifest(MergeSide::Base, bytes).map(Some)
        }
    }

    pub(in crate::merge) fn merge_review(
        &self,
        path: &MergeReviewPath,
        side: MergeSide,
        bytes: &[u8],
    ) -> Result<MergeReviewFile, MergeError> {
        if bytes.is_empty() {
            Ok(MergeReviewFile::empty(path.record()))
        } else {
            MergeReviewFile::parse(path.record(), bytes, self.bounds).map_err(|source| {
                MergeError::MergeReview {
                    side,
                    source: Box::new(source).into(),
                }
            })
        }
    }
}
