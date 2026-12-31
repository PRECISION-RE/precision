use std::io::Read;
use std::path::{Path, PathBuf};

use gix::ObjectId;
use gix::bstr::BStr;
use gix::refs::Target;
use gix::refs::transaction::{PreviousValue, RefEdit};
use precision_no_follow::{LookError, Reader};
use precision_version_control::{VersionControlError, WrittenCheckpoint};

use super::differences::managed_files;
use super::flush::sync_files;
#[cfg(feature = "fault-injection")]
use crate::constants::CHECKPOINT_REF_MOVED_BEFORE_FLUSH;
use crate::constants::{POST_COMMIT_HOOK, PROJECT_DIRECTORY};
use crate::repository::GixVersionControl;

impl GixVersionControl {
    /// Moves the current branch to the checkpoint commit, flushes the reference, its log and the index, and runs
    /// the post-commit hook.
    pub(crate) fn advance_to(
        &self,
        written: &WrittenCheckpoint,
    ) -> Result<(), VersionControlError> {
        let repo = self.repo();
        let commit_id = Self::object_id(written.commit())?;
        let tree_id = Self::object_id(written.tree())?;
        let parent = written.parent().map(Self::object_id).transpose()?;

        let head = repo
            .head()
            .map_err(|error| VersionControlError::git("read HEAD", error))?;
        let branch = head
            .referent_name()
            .ok_or(VersionControlError::DetachedHead)?
            .to_owned();
        let tip = Self::tip_object(&repo)?;
        if tip == Some(commit_id) {
            // The branch already moved, so only the flushes remain; they are repeated for the recovery.
        } else if tip == parent {
            Self::move_branch(&repo, &branch, commit_id, parent)?;
        } else {
            return Err(VersionControlError::TipMoved {
                expected: written.parent().cloned(),
                found: tip.map(Self::revision).transpose()?,
            });
        }
        cut!(self, CHECKPOINT_REF_MOVED_BEFORE_FLUSH);

        let branch_path = branch
            .as_bstr()
            .to_string()
            .split('/')
            .fold(PathBuf::new(), |path, component| path.join(component));
        sync_files(&[
            repo.git_dir().join(&branch_path),
            repo.git_dir().join("logs").join(&branch_path),
        ])?;
        self.update_index(&repo, tree_id)?;
        self.run_hook(&repo, POST_COMMIT_HOOK, &[])
    }

    /// Points `branch` at `commit` when it still points at `parent`, writing the reference log.
    fn move_branch(
        repo: &gix::Repository,
        branch: &gix::refs::FullName,
        commit: ObjectId,
        parent: Option<ObjectId>,
    ) -> Result<(), VersionControlError> {
        let expected = parent.map_or(PreviousValue::MustNotExist, |parent| {
            PreviousValue::ExistingMustMatch(Target::Object(parent))
        });
        let created = repo
            .find_commit(commit)
            .map_err(|error| VersionControlError::git("read the new commit", error))?;
        let summary = created
            .message()
            .map(|message| message.summary().to_string())
            .map_err(|error| VersionControlError::git("read the commit message", error))?;
        let edit = RefEdit::update(
            branch.clone(),
            commit,
            expected,
            format!("commit: {summary}"),
        );
        let committer = created
            .committer()
            .map_err(|error| VersionControlError::git("read the committer", error))?;
        repo.edit_references_as([edit], Some(committer))
            .map(drop)
            .map_err(|error| VersionControlError::git("move the branch", error))
    }

    /// Makes the index list the files of the checkpoint, so that the working tree reads as clean where it holds
    /// them, and leaves every other entry of the index alone.
    ///
    /// A file the working tree holds in another version, because a later entry changed it, is listed without the
    /// times of the disk file, so that git reads it as modified. A file the working tree lacks is listed too, and a
    /// file the checkpoint does not hold stays out of the index.
    fn update_index(
        &self,
        repo: &gix::Repository,
        tree: ObjectId,
    ) -> Result<(), VersionControlError> {
        let mut index = repo
            .open_index()
            .or_else(|_| repo.index_from_tree(&repo.empty_tree().id))
            .map_err(|error| VersionControlError::git("open the index", error))?;
        let blobs = managed_files(repo, Some(tree))?;
        index.remove_tree();
        index.remove_entries(|_, path, _| {
            let path = path.to_string();
            // The entry of the directory itself is a link a clone brought, which its files replace.
            blobs.contains_key(&path) || path == PROJECT_DIRECTORY || path.starts_with("precision/")
        });
        let mut reader = Reader::new(&self.root);
        for (relative, id) in &blobs {
            index.dangerously_push_entry(
                Self::stat_of_file_holding(repo, &mut reader, &self.root, relative, *id)?,
                *id,
                gix::index::entry::Flags::empty(),
                gix::index::entry::Mode::FILE,
                BStr::new(relative),
            );
        }
        index.sort_entries();
        index
            .write(
                gix::index::write::Options::default(),
                gix::fs::SharedPermissions::Umask,
            )
            .map_err(|error| VersionControlError::git("write the index", error))?;
        sync_files(&[repo.index_path()])
    }
    /// The times of the disk file when it holds the blob `id`, empty times when it holds anything else or is missing.
    fn stat_of_file_holding(
        repo: &gix::Repository,
        reader: &mut Reader,
        root: &Path,
        relative: &str,
        id: ObjectId,
    ) -> Result<gix::index::entry::Stat, VersionControlError> {
        let absolute = &relative
            .split('/')
            .fold(root.to_path_buf(), |path, component| path.join(component));
        // A link holds no version of the file, and the branch has moved already: git reads it as modified.
        let mut file = match reader.open(relative) {
            Ok(Some(file)) => file,
            Ok(None) | Err(LookError::Linked(_)) => return Ok(gix::index::entry::Stat::default()),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|source| VersionControlError::Io {
                path: absolute.clone(),
                source,
            })?;
        let held = gix::objs::compute_hash(repo.object_hash(), gix::objs::Kind::Blob, &bytes)
            .map_err(|error| VersionControlError::git("hash a file", error))?;
        if held != id {
            return Ok(gix::index::entry::Stat::default());
        }
        let metadata =
            gix::index::fs::Metadata::from_path_no_follow(absolute).map_err(|source| {
                VersionControlError::Io {
                    path: absolute.clone(),
                    source,
                }
            })?;
        gix::index::entry::Stat::from_fs(&metadata)
            .map_err(|error| VersionControlError::git("read file times", error))
    }
}
