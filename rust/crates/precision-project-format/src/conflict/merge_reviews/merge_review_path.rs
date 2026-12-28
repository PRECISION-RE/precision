use super::MergeReviewPathError;
use crate::MergeRecordId;
use crate::constants::{
    CONFLICTS_DIRECTORY, MERGE_REVIEWS_DIRECTORY, PATH_SEPARATOR, PROJECT_DIRECTORY,
};
use crate::layout::{has_record_prefix, parse_record_path, record_path};

const DIRECTORY: &[&str] = &[
    PROJECT_DIRECTORY,
    CONFLICTS_DIRECTORY,
    MERGE_REVIEWS_DIRECTORY,
];

/// Canonical file retaining immutable reviews of one semantic merge conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MergeReviewPath(MergeRecordId);

impl MergeReviewPath {
    pub(crate) fn is_directory(relative: &str) -> bool {
        relative.split(PATH_SEPARATOR).eq(DIRECTORY.iter().copied())
    }

    pub(crate) fn in_family(relative: &str) -> bool {
        has_record_prefix(relative, DIRECTORY)
    }

    /// File identity derived directly from the reviewed merge record.
    #[must_use]
    pub const fn for_record(record: MergeRecordId) -> Self {
        Self(record)
    }

    /// Semantic conflict identity shared by all reviews in this file.
    #[must_use]
    pub const fn record(&self) -> MergeRecordId {
        self.0
    }

    /// Project-relative path with the complete lowercase digest.
    #[must_use]
    pub fn relative_path(&self) -> String {
        record_path(DIRECTORY, self.0)
    }

    /// Parse only a canonical path in the merge-review namespace.
    ///
    /// # Errors
    /// [`MergeReviewPathError`] retaining component, extension and digest refusals.
    pub fn parse(relative: &str) -> Result<Self, MergeReviewPathError> {
        let (file, identity) = parse_record_path(
            relative,
            DIRECTORY,
            |path| MergeReviewPathError::NotAMergeReviewPath {
                path: path.to_owned(),
            },
            |component| MergeReviewPathError::FileExtension {
                component: component.to_owned(),
            },
        )?;
        identity
            .parse()
            .map(Self)
            .map_err(|source| MergeReviewPathError::Identifier {
                component: file.to_owned(),
                source,
            })
    }
}
