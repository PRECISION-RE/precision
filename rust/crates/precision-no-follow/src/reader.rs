use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::LookError;
use crate::folder::Folder;
use crate::held::names;

/// Opens files below one named folder, without following a link.
///
/// The folders of the last file stay held, so files given in the order of their paths cost one look for each
/// folder and one for each file.
#[derive(Debug)]
pub struct Reader {
    root: PathBuf,
    top: Option<Folder>,
    below: Vec<(OsString, Folder)>,
}

impl Reader {
    /// A reader of the files below `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            top: None,
            below: Vec::new(),
        }
    }

    /// The file at `relative` opened for reading, `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`LookError::Linked`] for a link on the way or at `relative` itself.
    /// [`LookError::Io`] when the way cannot be looked at, for a `relative` that is not made of names and for an
    /// entry that is not a file.
    pub fn open(&mut self, relative: impl AsRef<Path>) -> Result<Option<File>, LookError> {
        let names = names(relative.as_ref())?;
        let Some((last, above)) = names.split_last() else {
            return Ok(None);
        };
        let kept = self
            .below
            .iter()
            .zip(above)
            .take_while(|((held, _), name)| held == *name)
            .count();
        self.below.truncate(kept);
        let top = match self.top.take() {
            Some(top) => top,
            None => match Folder::root(&self.root) {
                Ok(top) => top,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(LookError::io(self.root.clone())(error)),
            },
        };
        let top = self.top.insert(top);
        for name in above.iter().skip(kept) {
            let folder = self.below.last().map_or(&*top, |(_, folder)| folder);
            match folder.folder(name) {
                Ok(Some(next)) => self.below.push(((*name).to_os_string(), next)),
                Ok(None) => return Ok(None),
                // Nothing is below what is not a folder.
                Err(LookError::Io { source, .. })
                    if source.kind() == io::ErrorKind::NotADirectory =>
                {
                    return Ok(None);
                }
                Err(error) => return Err(error),
            }
        }
        let folder = self.below.last().map_or(&*top, |(_, folder)| folder);
        folder.file(last)
    }
}
