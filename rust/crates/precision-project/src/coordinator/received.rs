//! What a project can bring with it from somewhere else, refused before it serves.

use std::io;
use std::path::{Path, PathBuf};

use precision_no_follow::LookError;
use precision_project_format::constants::PROJECT_DIRECTORY;
use precision_store::Store;
use precision_version_control::VersionControl;

use super::project::Project;
use crate::constants::{LOCAL_STATE_DIRECTORY, REPOSITORY_ENTRY};
use crate::error::ProjectError;

/// Refuses a local state of the project at `root` that a repository tracks, or that is one or holds one.
///
/// What a repository tracks was made where it was committed: its inputs name files of that place, and its reports
/// answer for analyses nobody ran here.
///
/// # Errors
///
/// [`ProjectError::LocalStateTracked`] with what is tracked, [`ProjectError::LocalStateRepository`], and the errors
/// of reading the repositories.
pub(crate) fn refuse_tracked_state<V: VersionControl>(
    root: &Path,
    version_control: &V,
) -> Result<(), ProjectError> {
    let state = root.join(LOCAL_STATE_DIRECTORY);
    // Asked first: the repositories answer about the entry itself, and until they hold nothing of it nothing here
    // follows a link that stands at it. What a repository holds leads where its author chose.
    let tracked = version_control.tracked_below(&state)?;
    if !tracked.is_empty() {
        return Err(ProjectError::LocalStateTracked {
            state: std::path::absolute(&state).unwrap_or(state),
            tracked,
        });
    }
    refuse_repository_state(&state)
}

/// Refuses a local state that holds a repository, whatever an index or a tip says of it.
/// git leaves the folder of a removed submodule on the disk, with the files it came with.
fn refuse_repository_state(state: &Path) -> Result<(), ProjectError> {
    let entry = state.join(REPOSITORY_ENTRY);
    match std::fs::symlink_metadata(&entry) {
        Ok(_) => Err(ProjectError::LocalStateRepository {
            state: std::path::absolute(state).unwrap_or_else(|_| state.to_path_buf()),
        }),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(())
        }
        Err(source) => Err(ProjectError::Io {
            path: entry,
            source,
        }),
    }
}

/// The local state of the project at `root`, made when it is missing, unless a repository tracks it.
///
/// # Errors
///
/// The errors of [`refuse_tracked_state`], and [`ProjectError::Io`] when the folder cannot be made.
pub(crate) fn local_state<V: VersionControl>(
    root: &Path,
    version_control: &V,
) -> Result<PathBuf, ProjectError> {
    let state = root.join(LOCAL_STATE_DIRECTORY);
    // Where nothing stands the folder is made first, so that a spelling a repository records is compared with a
    // folder that is there. An entry that stands, a link for one, is judged before anything is asked through it.
    let made = match std::fs::symlink_metadata(&state) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => std::fs::create_dir_all(&state),
        _ => Ok(()),
    };
    refuse_tracked_state(root, version_control)?;
    made.and_then(|()| std::fs::create_dir_all(&state))
        .map_err(|source| ProjectError::Io {
            path: state.clone(),
            source,
        })?;
    Ok(state)
}

/// Refuses a link in the project tree of `root`, the tree itself included.
///
/// # Errors
///
/// [`ProjectError::Linked`] for the first link, and [`ProjectError::Io`] when a directory cannot be looked at.
pub(crate) fn refuse_linked_tree(root: &Path) -> Result<(), ProjectError> {
    precision_no_follow::look_below(root, PROJECT_DIRECTORY).map_err(|error| match error {
        LookError::Linked(refused) => ProjectError::Linked(refused),
        LookError::Io { path, source } => ProjectError::Io { path, source },
    })
}

impl<S: Store, V: VersionControl> Project<S, V> {
    /// Refuses, as at the opening, a local state that a repository tracks, before a file of it is read during a
    /// session. A pull made meanwhile can have brought one.
    ///
    /// # Errors
    ///
    /// [`ProjectError::LocalStateTracked`] with what is tracked, [`ProjectError::LocalStateRepository`], and the
    /// errors of reading the repositories.
    pub fn refuse_received_state(&self) -> Result<(), ProjectError> {
        refuse_tracked_state(&self.root, &self.version_control)
    }
}
