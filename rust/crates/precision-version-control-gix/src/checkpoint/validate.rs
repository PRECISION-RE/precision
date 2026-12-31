use gix::ObjectId;
use precision_version_control::{RevisionId, VersionControlError, WrittenCheckpoint};

use super::new_objects;
use crate::repository::{GixVersionControl, Owner};

impl GixVersionControl {
    /// Checks the checkpoint against a fresh read of the repository: the commit and everything it newly reaches
    /// are present and hash to their names.
    pub(crate) fn validate_written(
        &self,
        written: &WrittenCheckpoint,
    ) -> Result<(), VersionControlError> {
        Self::validate_closure(&self.fresh_repository()?, written)
    }

    /// A repository opened anew, so that nothing cached hides what is on the disk.
    fn fresh_repository(&self) -> Result<gix::Repository, VersionControlError> {
        Self::open_repository(&self.root, Owner::AsFound)
    }

    /// Checks that the commit of `written` and every object it newly reaches are present and hash to their names.
    fn validate_closure(
        repo: &gix::Repository,
        written: &WrittenCheckpoint,
    ) -> Result<(), VersionControlError> {
        let commit_id = Self::object_id(written.commit())?;
        let tree_id = Self::object_id(written.tree())?;
        let parent = written.parent().map(Self::object_id).transpose()?;

        Self::check_object(repo, commit_id)?;
        let commit = repo
            .find_commit(commit_id)
            .map_err(Self::unreadable(commit_id))?;
        let committed_tree = commit
            .tree_id()
            .map_err(Self::unreadable(commit_id))?
            .detach();
        if committed_tree != tree_id {
            return Err(VersionControlError::CommitTreeMismatch {
                commit: commit_id.to_hex().to_string(),
            });
        }
        let parents: Vec<ObjectId> = commit.parent_ids().map(gix::Id::detach).collect();
        if parents != parent.into_iter().collect::<Vec<_>>() {
            return Err(VersionControlError::CommitParentMismatch {
                commit: commit_id.to_hex().to_string(),
            });
        }

        let base_tree = parent
            .map(|parent| Self::tree_of(repo, parent))
            .transpose()?;
        let reached =
            new_objects::collect(repo, tree_id, base_tree).map_err(|error| match error {
                VersionControlError::Git { source, .. } => VersionControlError::ObjectUnreadable {
                    object: tree_id.to_hex().to_string(),
                    source,
                },
                other => other,
            })?;
        for object in reached {
            Self::check_object(repo, object)?;
        }
        Ok(())
    }

    /// Checks that the object `id` is present, decodes and hashes to its name.
    pub(crate) fn check_object(
        repo: &gix::Repository,
        id: ObjectId,
    ) -> Result<(), VersionControlError> {
        let object = repo.find_object(id).map_err(Self::unreadable(id))?;
        let recomputed = gix::objs::compute_hash(repo.object_hash(), object.kind, &object.data)
            .map_err(Self::unreadable(id))?;
        if recomputed == id {
            Ok(())
        } else {
            Err(VersionControlError::ObjectHashMismatch {
                object: id.to_hex().to_string(),
            })
        }
    }

    /// The conversion of a failure to read the object `id` into the error that names it.
    pub(crate) fn unreadable<E: Into<Box<dyn std::error::Error + Send + Sync>>>(
        id: ObjectId,
    ) -> impl FnOnce(E) -> VersionControlError {
        move |source| VersionControlError::ObjectUnreadable {
            object: id.to_hex().to_string(),
            source: source.into(),
        }
    }

    /// The object a revision names.
    pub(crate) fn object_id(revision: &RevisionId) -> Result<ObjectId, VersionControlError> {
        ObjectId::from_hex(revision.as_str().as_bytes())
            .map_err(|error| VersionControlError::git("read an object name", error))
    }
}
