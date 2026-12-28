use precision_version_control::{RevisionId, VersionControlError};

use crate::project_tree::is_project_path;
use crate::repository::GixVersionControl;

impl GixVersionControl {
    /// Admits the tree mode and object-header size before loading file bytes.
    pub(crate) fn historical_project_file(
        &self,
        revision: &RevisionId,
        path: &str,
        limit_bytes: u64,
    ) -> Result<Option<Vec<u8>>, VersionControlError> {
        if !is_project_path(path) {
            return Err(VersionControlError::HistoricalPathRefused {
                path: path.to_owned(),
            });
        }
        let repo = self.repo();
        let commit = repo
            .find_commit(Self::object_id(revision)?)
            .map_err(|error| VersionControlError::git("read a historical file commit", error))?;
        let tree = commit
            .tree()
            .map_err(|error| VersionControlError::git("read a historical file tree", error))?;
        let Some(entry) = tree
            .lookup_entry(path.split('/').map(str::as_bytes))
            .map_err(|error| {
                VersionControlError::git("look up a historical project path", error)
            })?
        else {
            return Ok(None);
        };
        if !entry.mode().is_blob() {
            return Err(VersionControlError::HistoricalFileKind {
                revision: revision.clone(),
                path: path.to_owned(),
                mode: u32::from(entry.mode().value()),
            });
        }
        let header = repo
            .find_header(entry.object_id())
            .map_err(|error| VersionControlError::git("read a historical file header", error))?;
        if header.size() > limit_bytes {
            return Err(VersionControlError::HistoricalFileTooLarge {
                revision: revision.clone(),
                path: path.to_owned(),
                limit_bytes,
                actual_bytes: header.size(),
            });
        }
        let blob = repo
            .find_blob(entry.object_id())
            .map_err(|error| VersionControlError::git("read a historical file blob", error))?;
        let actual_bytes = blob.data.len() as u64;
        if actual_bytes > limit_bytes {
            return Err(VersionControlError::HistoricalFileTooLarge {
                revision: revision.clone(),
                path: path.to_owned(),
                limit_bytes,
                actual_bytes,
            });
        }
        Ok(Some(blob.data.clone()))
    }
}
