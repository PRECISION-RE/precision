use bon::Builder;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_version_control::{RevisionId, VersionControl};

use super::HistoricalMergeError;
use crate::ProjectFile;

#[derive(Builder)]
pub(super) struct HistoricalFileReader<'a> {
    version_control: &'a dyn VersionControl,
    bounds: &'a ResourceBounds,
}

impl HistoricalFileReader<'_> {
    pub(super) fn classify(path: &str) -> Result<ProjectFile, HistoricalMergeError> {
        ProjectFile::classify(path).map_err(|source| HistoricalMergeError::Path {
            path: path.to_owned(),
            source,
        })
    }

    pub(super) fn read(
        &self,
        revision: &RevisionId,
        path: &str,
    ) -> Result<Vec<u8>, HistoricalMergeError> {
        Self::classify(path)?;
        self.version_control
            .read_project_file(
                revision,
                path,
                self.bounds.limit(ResourceBound::ProjectFileSize),
            )
            .map(Option::unwrap_or_default)
            .map_err(|source| HistoricalMergeError::FileRead {
                revision: revision.clone(),
                path: path.to_owned(),
                source: Box::new(source).into(),
            })
    }
}
