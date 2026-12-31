use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use precision_version_control::VersionControlError;

use crate::constants::{
    ATTRIBUTES_FILE, IGNORE_FILE, PROJECT_DIRECTORY, TEMPORARY_FILE_PREFIX, TEMPORARY_FILE_SUFFIX,
};

/// A file the checkpoint puts in the commit: where it is, and the path it has in the repository.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ProjectFile {
    /// Path in the repository, components joined by `/`.
    pub(crate) relative: String,
    /// Path on the disk.
    pub(crate) absolute: PathBuf,
}

/// The two files that carry the setup of the repository and exist on the disk, sorted by path.
///
/// # Errors
///
/// [`VersionControlError::Linked`] when one of them is a link.
pub(crate) fn collect_managed(root: &Path) -> Result<Vec<ProjectFile>, VersionControlError> {
    let mut files = Vec::new();
    for managed in [ATTRIBUTES_FILE, IGNORE_FILE] {
        precision_no_follow::look(root, managed)?;
        let absolute = root.join(managed);
        if fs::symlink_metadata(&absolute).is_ok_and(|metadata| metadata.is_file()) {
            files.push(ProjectFile {
                relative: managed.to_owned(),
                absolute,
            });
        }
    }
    files.sort();
    Ok(files)
}

/// Lists the files of the working tree a checkpoint is compared with, sorted by path: every regular file of the
/// project tree and the two files that carry the setup of the repository.
///
/// The temporary files a crash left behind are not part of the project.
pub(crate) fn collect(root: &Path) -> Result<Vec<ProjectFile>, VersionControlError> {
    let mut files = collect_managed(root)?;
    precision_no_follow::look_below(root, PROJECT_DIRECTORY)?;
    walk(&root.join(PROJECT_DIRECTORY), PROJECT_DIRECTORY, &mut files)?;
    files.sort();
    Ok(files)
}

fn walk(
    directory: &Path,
    relative: &str,
    files: &mut Vec<ProjectFile>,
) -> Result<(), VersionControlError> {
    let listing = match fs::read_dir(directory) {
        Ok(listing) => listing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(VersionControlError::Io {
                path: directory.to_path_buf(),
                source,
            });
        }
    };
    for entry in listing {
        let io_error = |source| VersionControlError::Io {
            path: directory.to_path_buf(),
            source,
        };
        let entry = entry.map_err(io_error)?;
        let kind = entry.file_type().map_err(io_error)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let child_relative = format!("{relative}/{name}");
        if kind.is_dir() {
            walk(&entry.path(), &child_relative, files)?;
        } else if kind.is_file()
            && !(name.starts_with(TEMPORARY_FILE_PREFIX) && name.ends_with(TEMPORARY_FILE_SUFFIX))
        {
            files.push(ProjectFile {
                relative: child_relative,
                absolute: entry.path(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::collect;

    #[test]
    fn the_project_files_and_the_two_managed_files_are_listed_sorted_without_temporary_files() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("precision").join("entities").join("b");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("2.jsonl"), "x").unwrap();
        fs::write(nested.join("1.jsonl"), "x").unwrap();
        fs::write(nested.join(".precision-abc.tmp"), "x").unwrap();
        fs::write(root.path().join("precision").join("project.json"), "x").unwrap();
        fs::write(root.path().join(".gitignore"), "x").unwrap();
        fs::write(root.path().join("unrelated.txt"), "x").unwrap();

        let listed: Vec<String> = collect(root.path())
            .unwrap()
            .into_iter()
            .map(|file| file.relative)
            .collect();

        assert_eq!(
            listed,
            [
                ".gitignore",
                "precision/entities/b/1.jsonl",
                "precision/entities/b/2.jsonl",
                "precision/project.json",
            ]
        );
    }

    #[test]
    fn a_project_without_a_tree_lists_nothing() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(collect(root.path()).unwrap(), []);
    }
}
