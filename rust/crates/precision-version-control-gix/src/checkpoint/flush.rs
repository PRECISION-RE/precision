use std::collections::BTreeSet;
use std::fs;
#[cfg(not(unix))]
use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

use precision_version_control::VersionControlError;

/// Flushes the file at `path` to the disk; a read-only handle suffices on Unix.
#[cfg(unix)]
pub(crate) fn sync_file(path: &Path) -> io::Result<()> {
    fs::File::open(path)?.sync_all()
}

/// Flushes the file at `path` to the disk; Windows needs write access for the flush, which the objects git
/// writes there allow, since only Unix gets them read-only.
#[cfg(not(unix))]
pub(crate) fn sync_file(path: &Path) -> io::Result<()> {
    OpenOptions::new().write(true).open(path)?.sync_all()
}

/// Flushes the entries of the directory at `path` to the disk where the operating system lets a program do so.
///
/// Windows offers no directory flush to a program that opens files through the standard library; NTFS journals
/// the creation and the rename of a file, and the checkpoint validates what it wrote before it moves any
/// reference.
pub(crate) fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        fs::File::open(path)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        fs::metadata(path).map(|_| ())
    }
}

/// Flushes each of `paths` that is a file, then the directories that hold them.
///
/// A path that is not a file is skipped: an object written earlier may live in a pack, and a reference may be
/// packed.
pub(crate) fn sync_files(paths: &[PathBuf]) -> Result<(), VersionControlError> {
    let io_error = |path: &Path| {
        let path = path.to_path_buf();
        move |source| VersionControlError::Io { path, source }
    };
    let mut directories = BTreeSet::new();
    for path in paths {
        if path.is_file() {
            sync_file(path).map_err(io_error(path))?;
            if let Some(parent) = path.parent() {
                directories.insert(parent.to_path_buf());
            }
        }
    }
    for directory in directories {
        sync_directory(&directory).map_err(io_error(&directory))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{sync_file, sync_files};

    #[test]
    fn a_file_is_flushed_and_a_missing_path_is_skipped() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("object");
        fs::write(&file, "content").unwrap();
        sync_file(&file).unwrap();
        sync_files(&[file, directory.path().join("absent")]).unwrap();
    }
}
