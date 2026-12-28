use precision_version_control::{CommitMetadata, RevisionId, VersionControl};

use super::HistoricalMergeError;

pub(in crate::merge::evaluation) fn read_metadata(
    version_control: &dyn VersionControl,
    revision: &RevisionId,
) -> Result<CommitMetadata, HistoricalMergeError> {
    let metadata = version_control
        .commit_metadata(revision)
        .map_err(|source| HistoricalMergeError::Metadata {
            revision: revision.clone(),
            source: Box::new(source).into(),
        })?;
    if metadata.id() != revision {
        return Err(HistoricalMergeError::MetadataRevision {
            requested: revision.clone(),
            found: metadata.id().clone(),
        });
    }
    Ok(metadata)
}
