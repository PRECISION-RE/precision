use std::fs;
use std::io::{self, BufReader, Read};
use std::path::PathBuf;

use std::collections::BTreeSet;

use gix::ObjectId;
use gix::objs::tree::EntryKind;
use precision_no_follow::Reader;
use precision_version_control::{
    CheckpointFile, CheckpointRequest, PrecisionTrailers, RevisionId, VersionControlError,
    WrittenCheckpoint,
};

use super::flush::sync_files;
use super::new_objects;
use super::project_files::{self, ProjectFile};
#[cfg(feature = "fault-injection")]
use crate::constants::CHECKPOINT_OBJECTS_WRITTEN;
use crate::constants::{
    COMMIT_MESSAGE_FILE, COMMIT_MESSAGE_HOOK, PRE_COMMIT_HOOK, PROJECT_DIRECTORY,
};
use crate::project_tree::is_project_path;
use crate::repository::GixVersionControl;

impl GixVersionControl {
    /// The commit the current branch points at, `None` for a branch without commit.
    pub(crate) fn tip_object(
        repo: &gix::Repository,
    ) -> Result<Option<ObjectId>, VersionControlError> {
        let head = repo
            .head()
            .map_err(|error| VersionControlError::git("read HEAD", error))?;
        if head.is_unborn() {
            return Ok(None);
        }
        if head.is_detached() {
            return Err(VersionControlError::DetachedHead);
        }
        head.id()
            .map(|id| Some(id.detach()))
            .ok_or_else(|| VersionControlError::git("resolve HEAD", NoCommit))
    }

    /// The tree of the commit `commit`.
    pub(crate) fn tree_of(
        repo: &gix::Repository,
        commit: ObjectId,
    ) -> Result<ObjectId, VersionControlError> {
        repo.find_commit(commit)
            .and_then(|commit| commit.tree_id().map(gix::Id::detach))
            .map_err(|error| VersionControlError::git("read a commit", error))
    }

    /// Writes the objects of a checkpoint holding the project tree of the request, and flushes them.
    pub(crate) fn write_checkpoint_objects(
        &self,
        request: &CheckpointRequest,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        let repo = self.repo();
        let parent = Self::tip_object(&repo)?;
        let base_tree = parent
            .map(|parent| Self::tree_of(&repo, parent))
            .transpose()?;
        Self::check_paths(request.files())?;
        let managed = project_files::collect_managed(&self.root)?;

        self.run_hook(&repo, PRE_COMMIT_HOOK, &[])?;
        let tree = self.write_tree(&repo, base_tree, request.files(), &managed)?;
        let message = self.checked_message(&repo, &PrecisionTrailers::message_of(request))?;
        let signature = Self::signature(&repo, request)?;
        // The commit is built, signed when the configuration asks for it, and only then written: writing it unsigned
        // first would leave an unreachable commit object behind every signed checkpoint.
        let mut commit = gix::objs::Commit {
            message: message.as_str().into(),
            tree,
            author: signature.clone(),
            committer: signature,
            encoding: None,
            parents: parent.into_iter().collect(),
            extra_headers: Vec::new(),
        };
        if let Some(options) = repo
            .commit_signing_options_if_enabled()
            .map_err(|error| VersionControlError::git("read the signing configuration", error))?
        {
            commit = commit
                .sign(options)
                .map_err(|error| VersionControlError::git("sign the commit", error))?;
        }
        let commit_id = repo
            .write_object(&commit)
            .map_err(|error| VersionControlError::git("write the commit", error))?
            .detach();

        let mut written = new_objects::collect(&repo, tree, base_tree)?;
        written.push(commit_id);
        sync_files(&Self::loose_object_paths(&repo, &written))?;
        cut!(self, CHECKPOINT_OBJECTS_WRITTEN);

        Ok(WrittenCheckpoint::builder()
            .commit(Self::revision(commit_id)?)
            .tree(Self::revision(tree)?)
            .maybe_parent(parent.map(Self::revision).transpose()?)
            .build())
    }

    /// Writes the blobs of `files` and of the `managed` files read from the disk, and the trees above them,
    /// replacing the project tree and the managed files of the base tree, and returns the new root tree.
    fn write_tree(
        &self,
        repo: &gix::Repository,
        base_tree: Option<ObjectId>,
        files: &[CheckpointFile],
        managed: &[ProjectFile],
    ) -> Result<ObjectId, VersionControlError> {
        let base = base_tree.unwrap_or_else(|| repo.empty_tree().id);
        let mut editor = repo
            .edit_tree(base)
            .map_err(|error| VersionControlError::git("open the tree", error))?;
        editor
            .remove(PROJECT_DIRECTORY)
            .map_err(|error| VersionControlError::git("drop the old project tree", error))?;
        for file in files {
            let blob = repo
                .write_blob(file.bytes())
                .map_err(|error| VersionControlError::git("write a blob", error))?;
            editor
                .upsert(file.path(), EntryKind::Blob, blob)
                .map_err(|error| VersionControlError::git("add a file to the tree", error))?;
        }
        // A hook has run since the files were listed: each one is looked at again as it is read.
        let mut reader = Reader::new(&self.root);
        for file in managed {
            let bytes = read_managed(&mut reader, file)?;
            let blob = repo
                .write_blob(&bytes)
                .map_err(|error| VersionControlError::git("write a blob", error))?;
            editor
                .upsert(file.relative.as_str(), EntryKind::Blob, blob)
                .map_err(|error| VersionControlError::git("add a file to the tree", error))?;
        }
        editor
            .write()
            .map(gix::Id::detach)
            .map_err(|error| VersionControlError::git("write the trees", error))
    }

    /// Refuses a file outside the project tree, a path that climbs out of it and a path given twice.
    fn check_paths(files: &[CheckpointFile]) -> Result<(), VersionControlError> {
        let mut seen = BTreeSet::new();
        for file in files {
            let path = file.path();
            if !is_project_path(path) || !seen.insert(path) {
                return Err(VersionControlError::CheckpointPathRefused {
                    path: path.to_owned(),
                });
            }
        }
        Ok(())
    }

    /// The message once the commit-message hook has seen it; the hook may reword it.
    fn checked_message(
        &self,
        repo: &gix::Repository,
        message: &str,
    ) -> Result<String, VersionControlError> {
        let file = repo.git_dir().join(COMMIT_MESSAGE_FILE);
        fs::write(&file, message).map_err(|source| VersionControlError::Io {
            path: file.clone(),
            source,
        })?;
        self.run_hook(repo, COMMIT_MESSAGE_HOOK, &[file.as_os_str()])?;
        fs::read_to_string(&file).map_err(|source| VersionControlError::Io { path: file, source })
    }

    /// The signature a checkpoint is made under: the identity of the request, or the one the repository gives.
    fn signature(
        repo: &gix::Repository,
        request: &CheckpointRequest,
    ) -> Result<gix::actor::Signature, VersionControlError> {
        let (name, email) = if let Some(identity) = request.identity() {
            (identity.name().to_owned(), identity.email().to_owned())
        } else {
            let configured = repo
                .committer()
                .and_then(Result::ok)
                .ok_or(VersionControlError::NoIdentity)?;
            (configured.name.to_string(), configured.email.to_string())
        };
        Ok(gix::actor::Signature {
            name: name.into(),
            email: email.into(),
            time: gix::date::Time::now_local_or_utc(),
        })
    }

    /// The paths where git keeps the loose objects `ids`.
    pub(crate) fn loose_object_paths(repo: &gix::Repository, ids: &[ObjectId]) -> Vec<PathBuf> {
        ids.iter()
            .map(|id| {
                let hex = id.to_hex().to_string();
                let (fan_out, rest) = hex.split_at(2);
                repo.git_dir().join("objects").join(fan_out).join(rest)
            })
            .collect()
    }

    /// The revision named by an object.
    pub(crate) fn revision(id: ObjectId) -> Result<RevisionId, VersionControlError> {
        RevisionId::new(id.to_hex().to_string())
            .map_err(|error| VersionControlError::git("name a revision", error))
    }
}

/// The bytes of a file the checkpoint puts in its commit, read without following a link.
pub(crate) fn read_managed(
    reader: &mut Reader,
    file: &ProjectFile,
) -> Result<Vec<u8>, VersionControlError> {
    let failed = |source| VersionControlError::Io {
        path: file.absolute.clone(),
        source,
    };
    let opened = reader
        .open(&file.relative)?
        .ok_or_else(|| failed(io::ErrorKind::NotFound.into()))?;
    let mut bytes = Vec::new();
    BufReader::new(opened)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    Ok(bytes)
}

/// HEAD names a branch that has no commit to resolve to.
#[derive(Debug, thiserror::Error)]
#[error("HEAD resolves to no commit")]
struct NoCommit;
