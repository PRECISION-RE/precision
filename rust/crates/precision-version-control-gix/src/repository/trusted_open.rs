//! Opens a repository only when git would trust it: this account owns it, or `safe.directory` names it.
//!
//! The judgement of the owner and the reading of `safe.directory` are those of gix, which are those of git.
//! A repository of another account is refused before its hooks or its configuration serve.

use std::path::Path;

use gix::sec::Trust;
use precision_version_control::VersionControlError;

use super::real_path::real_path;
use crate::constants::{
    CONFIGURATION_FILE, INCLUDE_SECTIONS, REPOSITORY_ENTRY, WORKTREE_CONFIGURATION_FILE,
};

/// Who is taken to own the repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner {
    /// What the system says.
    AsFound,
    /// Another account, whatever the system says: the judgement a test cannot obtain without that account.
    #[cfg(feature = "fault-injection")]
    Another,
}

/// The repository whose working tree is `root`, which holds a repository entry.
/// The entry itself is opened: given the folder, the library would open it as a repository when its entry leads to
/// none, and serve a configuration and hooks that came with the tree.
///
/// # Errors
///
/// [`VersionControlError::RepositoryNotOwned`] when another account owns it and nothing trusts it.
/// [`VersionControlError::Git`] when it cannot be opened.
pub(crate) fn open(root: &Path, owner: Owner) -> Result<gix::Repository, VersionControlError> {
    let entry = root.join(REPOSITORY_ENTRY);
    let foreign = match owner {
        #[cfg(feature = "fault-injection")]
        Owner::Another => true,
        Owner::AsFound => !owned_by_this_account(root),
    };
    let options = || {
        let options = gix::open::Options::default();
        if foreign {
            options.with_trust(Trust::Reduced)
        } else {
            options
        }
    };
    // An include of a configuration that is not trusted yet could name a file of anywhere.
    if foreign && holds_includes(root) {
        refuse_untrusted(root, gix::open_opts(&entry, without_includes(options())))?;
    }
    refuse_untrusted(root, gix::open_opts(&entry, options()))
}

/// The repository when it was opened with full trust.
fn refuse_untrusted(
    root: &Path,
    opened: gix::Result<gix::Repository>,
) -> Result<gix::Repository, VersionControlError> {
    let repository =
        opened.map_err(|error| VersionControlError::git("open the repository", error))?;
    if repository.git_dir_trust() == Trust::Full {
        return Ok(repository);
    }
    Err(VersionControlError::RepositoryNotOwned {
        path: real_path(root).unwrap_or_else(|_| root.to_path_buf()),
    })
}

/// The options of an opening that follows no `include` of any configuration.
fn without_includes(options: gix::open::Options) -> gix::open::Options {
    let mut permissions = gix::open::Permissions::secure();
    permissions.config.includes = false;
    options.permissions(permissions)
}

/// Whether this account owns the repository entry, the directories it names and the working tree.
/// A repository that cannot be judged is left to the opening, which says why.
pub(crate) fn owned_by_this_account(root: &Path) -> bool {
    let judged = || -> Option<bool> {
        let entry = root.join(REPOSITORY_ENTRY);
        let kind = gix::discover::is_git(&entry).ok()?;
        let current = std::env::current_dir().ok()?;
        let (git_dir, work_dir) =
            gix::discover::repository::Path::from_dot_git_dir(entry.clone(), kind, &current)?
                .into_repository_and_work_tree_directories();
        let trust = gix::discover::repository::trust(
            &git_dir,
            work_dir.as_deref(),
            &current,
            (&entry, None),
        )
        .ok()?;
        Some(trust == Trust::Full)
    };
    judged().unwrap_or(true)
}

/// Whether a configuration of the repository itself includes another file.
fn holds_includes(root: &Path) -> bool {
    let Ok(repository) = gix::open_opts(
        root.join(REPOSITORY_ENTRY),
        gix::open::Options::isolated().with_trust(Trust::Reduced),
    ) else {
        return false;
    };
    [
        repository.common_dir().join(CONFIGURATION_FILE),
        repository.git_dir().join(WORKTREE_CONFIGURATION_FILE),
    ]
    .into_iter()
    .filter_map(|path| {
        gix::config::File::from_path_no_includes(path, gix::config::Source::Local).ok()
    })
    .any(|configuration| {
        configuration.sections().any(|section| {
            INCLUDE_SECTIONS.iter().any(|name| {
                section
                    .header()
                    .name()
                    .eq_ignore_ascii_case(name.as_bytes())
            })
        })
    })
}
