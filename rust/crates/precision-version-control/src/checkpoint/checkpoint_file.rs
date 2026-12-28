use std::fmt;

/// A file of the project tree a checkpoint commits: its path from the root of the repository, components joined
/// by `/`, and its complete content.
#[derive(Clone, PartialEq, Eq)]
pub struct CheckpointFile {
    path: String,
    bytes: Vec<u8>,
}

impl CheckpointFile {
    /// The file at `path` holding `bytes`.
    #[must_use]
    pub fn new(path: impl Into<String>, bytes: Vec<u8>) -> Self {
        Self {
            path: path.into(),
            bytes,
        }
    }

    /// Path of the file from the root of the repository.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Content of the file.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for CheckpointFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CheckpointFile")
            .field("path", &self.path)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}
