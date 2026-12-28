use precision_project_format::ProjectFile;

/// A file that holds neither what a pending entry replaces nor what it writes, with both versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DivergedFile {
    pub(crate) file: ProjectFile,
    pub(crate) tree: Option<Vec<u8>>,
    pub(crate) recorded: Option<Vec<u8>>,
}

impl DivergedFile {
    /// The changed file.
    #[must_use]
    pub const fn file(&self) -> ProjectFile {
        self.file
    }

    /// What the tree would hold after settling interrupted moves, `None` when the file is gone.
    #[must_use]
    pub fn tree(&self) -> Option<&[u8]> {
        self.tree.as_deref()
    }

    /// What the pending entry writes, `None` when it removes the file.
    #[must_use]
    pub fn recorded(&self) -> Option<&[u8]> {
        self.recorded.as_deref()
    }
}
