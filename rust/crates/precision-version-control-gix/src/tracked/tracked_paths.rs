use std::error::Error;
use std::fs;
use std::io;
use std::iter::successors;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use precision_version_control::{TrackedPath, VersionControlError};

use super::found::Found;
use super::judged::Judged;
use super::levels::Way;
use crate::constants::REPOSITORY_ENTRY;
use crate::repository::{GixVersionControl, real_path};

impl GixVersionControl {
    /// What the repositories whose working tree holds `folder` track of it, sorted.
    ///
    /// The repository of the project answers, then each repository above it.
    /// A project made in a folder of a cloned repository has a repository of its own, and what came with the clone
    /// is tracked by the one above.
    /// A link at `folder` is asked about as the entry it is, and followed only when nothing tracks it: it is then the
    /// user's own, and the folder it leads to answers.
    pub(crate) fn tracked_paths(
        &self,
        folder: &Path,
    ) -> Result<Vec<TrackedPath>, VersionControlError> {
        let (Some(parent), Some(name)) = (folder.parent(), folder.file_name()) else {
            return Ok(Vec::new());
        };
        let parent = real(parent)?;
        let named = parent.join(name);
        let held = self.held_along(&parent, &named)?;
        if !held.is_empty()
            || !fs::symlink_metadata(&named).is_ok_and(|entry| entry.file_type().is_symlink())
        {
            return Ok(held);
        }
        let Ok(used) = real(&named) else {
            return Ok(held);
        };
        self.held_along(&parent, &used)
    }

    /// What the repositories that hold `parent` track of `target`, whose folders no link leads to.
    fn held_along(
        &self,
        parent: &Path,
        target: &Path,
    ) -> Result<Vec<TrackedPath>, VersionControlError> {
        let own = real(&self.root)?;
        let mut found = Found::default();
        for working_tree in parent.ancestors() {
            match fs::symlink_metadata(working_tree.join(REPOSITORY_ENTRY)) {
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) =>
                {
                    continue;
                }
                Err(error) => {
                    self.tell_once(working_tree, &error);
                    continue;
                }
            }
            let Some(way) = target
                .strip_prefix(working_tree)
                .ok()
                .filter(|relative| !relative.as_os_str().is_empty())
                .map(|relative| Way::new(working_tree, relative))
            else {
                continue;
            };
            let judged = if working_tree == own {
                Judged::own(self.repo(), working_tree)
            } else {
                self.above(working_tree)?
            };
            judged.add(&way, &mut found, &mut |cause| {
                self.tell_once(working_tree, cause);
            })?;
        }
        Ok(found.into_paths())
    }

    /// Warns once for each repository above the project that this machine cannot read.
    pub(super) fn tell_once(&self, working_tree: &Path, cause: &(dyn Error + 'static)) {
        let first = self
            .told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(working_tree.to_path_buf());
        if first {
            let causes: Vec<String> = successors(Some(cause), |&cause| cause.source())
                .map(ToString::to_string)
                .collect();
            tracing::warn!(
                repository = %working_tree.display(),
                cause = %causes.join(": "),
                "a repository above the project cannot be read, so what it tracks of the project is not known"
            );
        }
    }
}

/// The path of `path` as the file system holds it, its links followed.
fn real(path: &Path) -> Result<PathBuf, VersionControlError> {
    real_path(path).map_err(|source| VersionControlError::Io {
        path: path.to_path_buf(),
        source,
    })
}
