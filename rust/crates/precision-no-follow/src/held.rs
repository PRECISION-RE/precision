use std::ffi::OsStr;
use std::fs;
use std::io;
use std::ops::Deref;
use std::path::{Component, Path, PathBuf};

use crate::error::{LinkRefused, LookError};
use crate::folder::Folder;

/// A path below the named folder with no link on its way.
/// The folders above it are held while this value lives.
#[derive(Debug)]
pub struct Held {
    path: PathBuf,
    _folders: Vec<Folder>,
}

impl Deref for Held {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for Held {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

/// Looks at the way to `relative` below `root` and holds the folders of it that exist.
///
/// # Errors
///
/// [`LookError::Linked`] for a link on the way or at `relative` itself.
/// [`LookError::Io`] when the way cannot be looked at, and for a `relative` that is not made of names.
pub fn hold(root: &Path, relative: impl AsRef<Path>) -> Result<Held, LookError> {
    walk(root, relative.as_ref(), Missing::Left)
}

/// [`hold`], after the folders above `relative` that are missing are made, so that each of them is held.
///
/// # Errors
///
/// The errors of [`hold`], and those of the system when a folder cannot be made.
pub fn hold_for_writing(root: &Path, relative: impl AsRef<Path>) -> Result<Held, LookError> {
    walk(root, relative.as_ref(), Missing::Made)
}

/// What becomes of a folder on the way that does not exist.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Missing {
    Left,
    Made,
}

/// The names of `relative`, refused when one of them leads elsewhere than into the folder before it.
pub(crate) fn names(relative: &Path) -> Result<Vec<&OsStr>, LookError> {
    relative
        .components()
        .map(|component| match component {
            Component::Normal(name) => Ok(name),
            _ => Err(LookError::Io {
                path: relative.to_path_buf(),
                source: io::ErrorKind::InvalidInput.into(),
            }),
        })
        .collect()
}

fn walk(root: &Path, relative: &Path, missing: Missing) -> Result<Held, LookError> {
    let names = names(relative)?;
    let path = root.join(relative);
    let mut folders = Vec::new();
    let Some((last, above)) = names.split_last() else {
        return Ok(Held {
            path,
            _folders: folders,
        });
    };
    let mut folder = match Folder::root(root) {
        Ok(folder) => folder,
        // Nothing to look at below a folder that is not there.
        Err(error) if error.kind() == io::ErrorKind::NotFound && missing == Missing::Left => {
            return Ok(Held {
                path,
                _folders: folders,
            });
        }
        Err(error) => return Err(LookError::io(root.to_path_buf())(error)),
    };
    for name in above {
        let mut next = match folder.folder(name) {
            Ok(next) => next,
            // Nothing is below what is not a folder, so no link is: the change itself says what is wrong.
            Err(LookError::Io { source, .. }) if source.kind() == io::ErrorKind::NotADirectory => {
                folders.push(folder);
                return Ok(Held {
                    path,
                    _folders: folders,
                });
            }
            Err(error) => return Err(error),
        };
        if next.is_none() && missing == Missing::Made {
            let made = folder.path().join(name);
            match fs::create_dir(&made) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                    return Err(LookError::io(made)(error));
                }
                _ => next = folder.folder(name)?,
            }
        }
        let Some(next) = next else {
            folders.push(folder);
            return Ok(Held {
                path,
                _folders: folders,
            });
        };
        folders.push(std::mem::replace(&mut folder, next));
    }
    let entry = folder.path().join(last);
    match fs::symlink_metadata(&entry) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(LookError::Linked(LinkRefused::new(
                root,
                entry,
                leads_to_folder(&metadata),
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(LookError::io(entry)(error)),
    }
    folders.push(folder);
    Ok(Held {
        path,
        _folders: folders,
    })
}

/// Whether the system holds the link `metadata` as a link to a folder.
pub(crate) fn leads_to_folder(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        std::os::windows::fs::FileTypeExt::is_symlink_dir(&metadata.file_type())
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}
