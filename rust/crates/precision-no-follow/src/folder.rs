use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::{LinkRefused, LookError};
use crate::platform::{self, Refused};

/// The folder the user named, or one below it that no link leads to.
/// It is held while this value lives.
#[derive(Debug)]
pub struct Folder {
    root: PathBuf,
    path: PathBuf,
    handle: File,
}

impl Folder {
    /// The folder the user named, a link of its own followed.
    ///
    /// # Errors
    ///
    /// The answer of the system when it is not a folder that can be opened.
    pub fn root(root: &Path) -> io::Result<Self> {
        Ok(Self {
            root: root.to_path_buf(),
            path: root.to_path_buf(),
            handle: platform::open_root(root)?,
        })
    }

    /// The path of this folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The folder `name` of this one, `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`LookError::Linked`] for a link, [`LookError::Io`] for anything else that is not a folder to open.
    pub fn folder(&self, name: &OsStr) -> Result<Option<Self>, LookError> {
        let opened = platform::open_entry_folder(&self.handle, &self.path, name);
        Ok(self.entry(name, opened)?.map(|handle| Self {
            root: self.root.clone(),
            path: self.path.join(name),
            handle,
        }))
    }

    /// The file `name` of this folder opened for reading, `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`LookError::Linked`] for a link, [`LookError::Io`] for anything else that cannot be opened as a file.
    pub fn file(&self, name: &OsStr) -> Result<Option<File>, LookError> {
        let opened = platform::open_entry_file(&self.handle, &self.path, name);
        self.entry(name, opened)
    }

    fn entry(
        &self,
        name: &OsStr,
        opened: Result<File, Refused>,
    ) -> Result<Option<File>, LookError> {
        match opened {
            Ok(handle) => Ok(Some(handle)),
            Err(Refused::Link { folder }) => Err(LookError::Linked(LinkRefused::new(
                &self.root,
                self.path.join(name),
                folder,
            ))),
            Err(Refused::System(error)) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(Refused::System(source)) => Err(LookError::Io {
                path: self.path.join(name),
                source,
            }),
        }
    }
}
