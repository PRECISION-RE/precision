//! A repository that names another place is not opened for another account before it is allowed.
//!
//! Opening a repository already follows where it says to go: a `.git` file, a `commondir`, the alternates of its
//! objects, a link where one of its folders or files belongs. Another account can name a share or a pipe there, so
//! these are looked at without following, before anything opens the repository.

use std::fs;
use std::path::Path;

use gix::bstr::ByteSlice;
use gix::config::source::Kind;
use precision_version_control::VersionControlError;

use super::real_path::real_path;
use super::trusted_open::Owner;
use crate::constants::{
    ALTERNATES_FILES, COMMON_DIRECTORY_FILE, REPOSITORY_ENTRY, REPOSITORY_FILES,
    REPOSITORY_FOLDERS, SAFE_DIRECTORY_KEY,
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

/// Whether this account owns the folder that holds the repository, then its entry.
/// The entry of a folder of another account is not asked about: the question follows a link.
fn owned_at_first_sight(working_tree: &Path, owner: Owner) -> bool {
    match owner {
        #[cfg(feature = "fault-injection")]
        Owner::Another => false,
        Owner::AsFound => [
            working_tree.to_path_buf(),
            working_tree.join(REPOSITORY_ENTRY),
        ]
        .iter()
        .all(|path| gix::sec::identity::is_path_owned_by_current_user(path).unwrap_or(false)),
    }
}

/// Whether the repository entry is anything but a directory that keeps its objects and references itself, in plain
/// folders and files.
fn names_another_place(working_tree: &Path) -> bool {
    let entry = working_tree.join(REPOSITORY_ENTRY);
    match fs::symlink_metadata(&entry) {
        // The parts first: what names another place is looked for below folders found plain.
        Ok(metadata) if metadata.is_dir() => {
            !holds_plain_parts(&entry)
                || [COMMON_DIRECTORY_FILE]
                    .iter()
                    .chain(&ALTERNATES_FILES)
                    .any(|name| fs::symlink_metadata(entry.join(name)).is_ok())
        }
        Ok(_) => true,
        Err(_) => false,
    }
}

/// Whether each folder and file an opening reads is plain where it is there, none of them followed.
/// A folder is looked at before what it holds.
fn holds_plain_parts(git_dir: &Path) -> bool {
    let plain = |name: &&str, is_of_its_kind: fn(&fs::Metadata) -> bool| {
        fs::symlink_metadata(git_dir.join(name))
            .ok()
            .is_none_or(|found| is_of_its_kind(&found))
    };
    REPOSITORY_FOLDERS
        .iter()
        .all(|name| plain(name, fs::Metadata::is_dir))
        && REPOSITORY_FILES
            .iter()
            .all(|name| plain(name, fs::Metadata::is_file))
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::names_another_place;
    use crate::constants::REPOSITORY_ENTRY;

    /// A working tree whose repository entry holds what a repository holds, all of it plain.
    fn plain() -> tempfile::TempDir {
        let working_tree = tempfile::tempdir().unwrap();
        let git_dir = working_tree.path().join(REPOSITORY_ENTRY);
        for folder in ["objects/info", "refs/heads"] {
            fs::create_dir_all(git_dir.join(folder)).unwrap();
        }
        for file in ["HEAD", "config", "packed-refs"] {
            fs::write(git_dir.join(file), "").unwrap();
        }
        working_tree
    }

    fn part(working_tree: &Path, name: &str) -> PathBuf {
        working_tree.join(REPOSITORY_ENTRY).join(name)
    }

    #[test]
    fn a_repository_of_plain_folders_and_files_names_no_other_place() {
        let working_tree = plain();
        assert!(!names_another_place(working_tree.path()));
        // What is not there is followed nowhere.
        fs::remove_file(part(working_tree.path(), "packed-refs")).unwrap();
        fs::remove_dir_all(part(working_tree.path(), "objects")).unwrap();
        assert!(!names_another_place(working_tree.path()));
    }

    #[test]
    fn a_folder_that_is_a_link_or_a_file_names_another_place() {
        for name in ["objects", "objects/info", "refs"] {
            let working_tree = plain();
            let elsewhere = tempfile::tempdir().unwrap();
            let folder = part(working_tree.path(), name);
            fs::remove_dir_all(&folder).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(elsewhere.path(), &folder).unwrap();
            #[cfg(windows)]
            std::os::windows::fs::symlink_dir(elsewhere.path(), &folder).unwrap();
            assert!(names_another_place(working_tree.path()), "a linked {name}");

            // A link to a folder is removed as a folder on one system and as a file on the other.
            fs::remove_dir(&folder)
                .or_else(|_| fs::remove_file(&folder))
                .unwrap();
            fs::write(&folder, "").unwrap();
            assert!(names_another_place(working_tree.path()), "a file at {name}");
        }
    }

    #[test]
    fn a_file_that_is_a_link_or_a_folder_names_another_place() {
        for name in ["HEAD", "config", "packed-refs"] {
            let working_tree = plain();
            let elsewhere = tempfile::NamedTempFile::new().unwrap();
            let file = part(working_tree.path(), name);
            fs::remove_file(&file).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(elsewhere.path(), &file).unwrap();
            #[cfg(windows)]
            std::os::windows::fs::symlink_file(elsewhere.path(), &file).unwrap();
            assert!(names_another_place(working_tree.path()), "a linked {name}");

            fs::remove_file(&file).unwrap();
            fs::create_dir(&file).unwrap();
            assert!(
                names_another_place(working_tree.path()),
                "a folder at {name}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_where_a_file_belongs_names_another_place() {
        for name in ["HEAD", "config", "packed-refs"] {
            let working_tree = plain();
            let pipe = part(working_tree.path(), name);
            fs::remove_file(&pipe).unwrap();
            let made = std::process::Command::new("mkfifo").arg(&pipe).status();
            assert!(made.unwrap().success());
            assert!(names_another_place(working_tree.path()), "a pipe at {name}");
        }
    }
}
