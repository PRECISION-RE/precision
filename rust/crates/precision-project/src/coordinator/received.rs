//! What a project can bring with it from somewhere else, refused before it serves.

use std::path::Path;

use precision_no_follow::LookError;
use precision_project_format::constants::PROJECT_DIRECTORY;

use crate::error::ProjectError;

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
