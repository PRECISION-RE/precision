//! A repository that names another place is not opened for another account before it is allowed.
//!
//! Opening a repository already follows where it says to go: a `.git` file, a `commondir`, the alternates of its
//! objects. Another account can name a share or a pipe there, so these are looked at without following, before
//! anything opens the repository.

use std::fs;
use std::path::Path;

use gix::bstr::ByteSlice;
use gix::config::source::Kind;
use precision_version_control::VersionControlError;

use super::real_path::real_path;
use super::trusted_open::Owner;
use crate::constants::{
    ALTERNATES_FILES, COMMON_DIRECTORY_FILE, REPOSITORY_ENTRY, SAFE_DIRECTORY_KEY,
};

/// Refuses the repository of `working_tree` when another account owns it, it names another place and nothing in the
/// configuration of this account allows it.
///
/// # Errors
///
/// [`VersionControlError::RepositoryNotOwned`] for such a repository.
pub(crate) fn refuse_unallowed_redirection(
    working_tree: &Path,
    owner: Owner,
) -> Result<(), VersionControlError> {
    if owned_at_first_sight(working_tree, owner)
        || !names_another_place(working_tree)
        || allowed(working_tree)
    {
        return Ok(());
    }
    Err(VersionControlError::RepositoryNotOwned {
        path: real_path(working_tree).unwrap_or_else(|_| working_tree.to_path_buf()),
    })
}

/// Whether this account owns the entry and the folder that holds it, neither of them followed.
fn owned_at_first_sight(working_tree: &Path, owner: Owner) -> bool {
    match owner {
        #[cfg(feature = "fault-injection")]
        Owner::Another => false,
        Owner::AsFound => [
            working_tree.join(REPOSITORY_ENTRY),
            working_tree.to_path_buf(),
        ]
        .iter()
        .all(|path| gix::sec::identity::is_path_owned_by_current_user(path).unwrap_or(false)),
    }
}

/// Whether the repository entry is anything but a directory that keeps its objects and references itself.
fn names_another_place(working_tree: &Path) -> bool {
    let entry = working_tree.join(REPOSITORY_ENTRY);
    match fs::symlink_metadata(&entry) {
        Ok(metadata) if metadata.is_dir() => [COMMON_DIRECTORY_FILE]
            .iter()
            .chain(&ALTERNATES_FILES)
            .any(|name| fs::symlink_metadata(entry.join(name)).is_ok()),
        Ok(_) => true,
        Err(_) => false,
    }
}

/// Whether `safe.directory` of the system or of this account names `working_tree`, as git reads it.
fn allowed(working_tree: &Path) -> bool {
    let Ok(configuration) = gix::config::File::from_globals() else {
        return false;
    };
    let mut protected = |metadata: &gix::config::file::Metadata| {
        matches!(metadata.source.kind(), Kind::System | Kind::Global)
    };
    let Some(directories) = configuration.strings_filter(SAFE_DIRECTORY_KEY, &mut protected) else {
        return false;
    };
    let asked = real_path(working_tree).unwrap_or_else(|_| working_tree.to_path_buf());
    let mut named = false;
    for directory in directories {
        // An empty value takes back what came before it.
        if directory.is_empty() {
            named = false;
            continue;
        }
        if directory.as_bstr() == "*" {
            named = true;
            continue;
        }
        let Ok(directory) = directory.to_str() else {
            continue;
        };
        let below = directory.strip_suffix("/*");
        let directory = below.unwrap_or(directory);
        let directory = directory
            .strip_prefix("~/")
            .and_then(|rest| gix::path::env::home_dir().map(|home| home.join(rest)))
            .unwrap_or_else(|| Path::new(directory).to_path_buf());
        if !directory.is_absolute() {
            continue;
        }
        let directory = real_path(&directory).unwrap_or(directory);
        named |= match below {
            Some(_) => asked.starts_with(&directory),
            None => asked == directory,
        };
    }
    named
}
